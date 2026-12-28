"""Tests for the scripts that import, move and record benchmark results.

Run with: python3 -m unittest discover scripts
Nothing here touches the network, a cloud machine or the real benchmarks.db.
"""
import contextlib
import io
import json
import os
import sqlite3
import struct
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).parent))

import analyze_trace
import benchmark_suite
import build_dashboard_db
import cloud_benchmark
import compare_restart_modes
import correct_results
import download_competition_instances
import import_competition_data
import init_benchmarks_db
import migrate_benchmarks_db
import split_competition_data

H1, H2, H3 = "1" * 32, "2" * 32, "3" * 32


class DatabaseCase(unittest.TestCase):
    """A small benchmarks.db: one name shared by two puzzles, as in 2017/2018."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dir = Path(folder.name)
        self.db = self.dir / "benchmarks.db"
        self.conn = sqlite3.connect(self.db)
        self.addCleanup(self.conn.close)
        self.conn.executescript(init_benchmarks_db.SCHEMA)
        self.conn.executescript(f"""
            CREATE TABLE instances (hash TEXT, family TEXT, result TEXT);
            CREATE TABLE instance_files (hash TEXT, value TEXT);
            CREATE TABLE instance_tracks (hash TEXT, value TEXT);
            INSERT INTO instances VALUES ('{H1}', 'f', 'sat'), ('{H2}', 'f', 'sat'), ('{H3}', 'f', 'unsat');
            INSERT INTO instance_files VALUES
                ('{H1}', 'fla-400-1.cnf.xz'), ('{H2}', 'fla-400-1.cnf.xz'), ('{H3}', 'only.cnf.xz');
            INSERT INTO instance_tracks VALUES ('{H1}', 'random_2017'), ('{H2}', 'random_2018');
            INSERT INTO runs (run_id, solver_version, git_commit, timestamp, timeout_s)
                VALUES ('r', '1', 'c', 't', 100);
            INSERT INTO results (run_id, instance_hash, status, time_s)
                VALUES ('r', '{H1}', 'SATISFIABLE', 1.0);
        """)
        for module in (benchmark_suite, import_competition_data, split_competition_data):
            patch = mock.patch.object(module, "BENCHMARKS_DB", self.db)
            patch.start()
            self.addCleanup(patch.stop)
        quiet = contextlib.redirect_stdout(io.StringIO())
        quiet.__enter__()
        self.addCleanup(quiet.__exit__, None, None, None)

    def rows(self, sql):
        return self.conn.execute(sql).fetchall()


class ImportTest(DatabaseCase):
    def test_competition_file_with_names_and_verified_answers(self):
        path = self.dir / "random.csv"
        path.write_text(
            "benchmark,solver,configuration,wallclock time,status,result\n"
            "cnf/x/fla-400-1.cnf,A,default,2.5,complete,SAT-VERIFIED\n"
            "cnf/x/fla-400-1.cnf,B,default,5000.1,timeout(wallclock),UNKNOWN\n"
            "cnf/x/nobody-knows.cnf,A,default,1,complete,SAT-VERIFIED\n"
        )
        import_competition_data.import_generic_csv(path, "random_2018")
        self.assertEqual(
            self.rows("SELECT instance_hash, solver, status, time_s FROM competition_results ORDER BY solver"),
            [(H2, "A", "SAT", 2.5), (H2, "B", "UNKNOWN", 5000.1)],
        )

    def test_a_solved_unsat_puzzle_is_not_sat(self):
        path = self.dir / "anni.csv"
        path.write_text(
            "hash,benchmark,verified-result,claimed-result,A,B\n"
            f"{H1},x,sat,sat,3,10000\n{H3},y,unsat,unsat,4,10000\n"
        )
        import_competition_data.import_anniversary_data(path)
        self.assertEqual(
            self.rows("SELECT instance_hash, solver, status FROM competition_results ORDER BY 1, 2"),
            [(H1, "A", "SAT"), (H1, "B", "TIMEOUT"), (H3, "A", "UNSAT"), (H3, "B", "TIMEOUT")],
        )


class BestTimesTest(DatabaseCase):
    def official(self, *rows):
        self.conn.executemany("INSERT OR REPLACE INTO competition_results VALUES (?, 'c', ?, 'SAT', ?)", rows)
        self.conn.commit()

    def best(self):
        return self.rows("SELECT best_solver, best_time_s FROM competition_best")

    def test_a_result_without_a_time_is_no_best_time(self):
        self.official((H1, "no-time", None), (H1, "slow", 9.0), (H1, "fast", 2.0))
        migrate_benchmarks_db.populate_competition_best(self.conn.cursor())
        self.assertEqual(self.best(), [("fast", 2.0)])

    def test_best_times_and_archive_survive_a_second_split(self):
        archive = self.dir / "competition_archive.db"
        with mock.patch.object(split_competition_data, "ARCHIVE_DB", archive):
            self.official((H1, "fast", 2.0))
            split_competition_data.split_competition_data()
            migrate_benchmarks_db.populate_competition_best(self.conn.cursor())
            self.assertEqual(self.best(), [("fast", 2.0)])
            self.official((H1, "later", 7.0))
            split_competition_data.split_competition_data()
        self.assertEqual(self.best(), [("fast", 2.0)])
        with contextlib.closing(sqlite3.connect(archive)) as kept:
            self.assertEqual(kept.execute("SELECT count(*) FROM competition_results").fetchone(), (2,))


class NamesTest(DatabaseCase):
    def test_two_puzzles_with_one_name_become_two_files(self):
        body = {H1: b"one", H2: b"two"}

        def fetch(request, timeout):
            return io.BytesIO(body[request.full_url.rsplit("/", 1)[1]])

        with mock.patch("urllib.request.urlopen", fetch):
            for puzzle in (H1, H2):
                path, status = download_competition_instances.download_instance(
                    puzzle, "fla-400-1.cnf", self.dir / "cnf"
                )
                self.assertEqual(status, "downloaded")
                self.assertEqual(Path(path).read_bytes(), body[puzzle])
                self.assertEqual(benchmark_suite.compute_instance_hash(path), puzzle)

    def test_repair_uses_a_name_only_when_one_puzzle_has_it(self):
        def name_hash(name):
            return benchmark_suite.hashlib.sha256(name.encode()).hexdigest()

        shared, single = name_hash("fla-400-1.cnf"), name_hash("only.cnf")
        for value in (shared, single):
            self.conn.execute("INSERT INTO results (run_id, instance_hash, status) VALUES ('r', ?, 'x')", (value,))
        self.assertEqual(build_dashboard_db.repair_hashes(self.conn), 1)
        self.assertEqual(
            {row[0] for row in self.rows("SELECT instance_hash FROM results")}, {H1, H3, shared}
        )

    def test_a_correction_moves_only_the_listed_row_and_only_once(self):
        listed = self.dir / "corrections.csv"
        listed.write_text(
            "run_id,time_s,recorded_hash,correct_hash\n"
            f"r,1.0,{H1},{H2}\n"  # the wrong row
            f"r,9.0,{H2},{H3}\n"  # same run and puzzle, another time: not this row
        )
        with mock.patch.object(correct_results, "CORRECTIONS", listed):
            self.assertEqual(correct_results.correct_results(self.conn), 1)
            self.assertEqual(correct_results.correct_results(self.conn), 0)
        self.assertEqual(self.rows("SELECT instance_hash, time_s FROM results"), [(H2, 1.0)])


class TimingTest(unittest.TestCase):
    def test_cpu_time_is_the_run_s_own(self):
        busy = [sys.executable, "-c", "import time\nwhile time.process_time() < 0.6: pass"]
        idle = [sys.executable, "-c", "import time; time.sleep(1.5)"]
        with tempfile.NamedTemporaryFile("w", suffix=".cnf") as cnf:
            cnf.write("p cnf 1 1\n1 0\n")
            cnf.flush()
            found = {}

            def run(name, cmd):
                found[name] = benchmark_suite.run_solver_with_args(cmd, cnf.name, 30)

            threads = [threading.Thread(target=run, args=a) for a in (("busy", busy), ("idle", idle))]
            for thread in threads:
                thread.start()
            for thread in threads:
                thread.join()
        self.assertGreaterEqual(found["busy"]["cpu_time_s"], 0.6)
        self.assertLess(found["idle"]["cpu_time_s"], 0.5)

    def test_timeout_and_output(self):
        out, _, wall, _, late = benchmark_suite.run_timed(["sh", "-c", "echo s SATISFIABLE; exec sleep 20"], 0.5)
        self.assertTrue(late)
        self.assertEqual(out, "s SATISFIABLE\n")
        self.assertLess(wall, 5)
        self.assertFalse(benchmark_suite.run_timed(["sh", "-c", "exit 3"], 5)[4])

    def test_giving_up_early_costs_twice_the_limit(self):
        total = {"time": 10.0, "solved": 2, "timeouts": 1}
        self.assertEqual(compare_restart_modes.par2(total, 100), 210.0)


class CloudRunTest(DatabaseCase):
    def run_cloud(self, names, finished):
        vm = mock.Mock(instance_name="spinsat-bench-1", zone="z", project="p", gcs_results_uri="gs://r")
        vm.download_results.return_value = {
            "run_id": "cloud", "tag": "", "timeout_s": 100, "solvers": ["spinsat"],
            "environment": {"solver_version": "9.9.9"},
            "instances": [
                {"instance": n, "path": "", "spinsat": {"status": "SATISFIABLE", "time_s": 1.0}}
                for n in finished
            ],
        }
        args = SimpleNamespace(
            cloud_zone="z", cloud_machine="m", cloud_on_demand=False, cloud_max_hours=1,
            cloud_parallelism=8, cloud_bucket=None, cloud_results_bucket="b", cloud_project="p",
            dry_run=False, cloud_gcs_instances=None, solver_args="", timeout=100, tag="", record=True,
        )
        with (
            mock.patch.object(cloud_benchmark, "CloudBenchmark", return_value=vm),
            mock.patch.object(benchmark_suite, "RESULTS_DIR", self.dir / "results"),
        ):
            benchmark_suite.cloud_run(args, names, "s")
        return vm, self.rows("SELECT solver_version FROM runs WHERE run_id <> 'r'")

    def test_a_run_with_missing_puzzles_is_not_recorded_and_the_vm_stays(self):
        a, b = f"{H1}-a.cnf", f"{H2}-b.cnf"
        vm, runs = self.run_cloud([a, b], [a])
        self.assertEqual(runs, [])
        vm.delete_instance.assert_not_called()

    def test_a_whole_run_is_recorded_under_the_version_that_ran(self):
        a, b = f"{H1}-a.cnf", f"{H2}-b.cnf"
        vm, runs = self.run_cloud([f"x/{a}", f"x/{b}"], [a, b])
        self.assertEqual(runs, [("9.9.9",)])
        vm.delete_instance.assert_called_once()

    def test_two_files_with_one_name_are_refused(self):
        vm, runs = self.run_cloud(["2017/a.cnf", "2018/a.cnf"], ["a.cnf"])
        vm.create_instance.assert_not_called()
        self.assertEqual(runs, [])

    def test_recovery_looks_at_the_old_run_s_results(self):
        vm = cloud_benchmark.CloudBenchmark()
        vm.attach("spinsat-bench-20260322-085915")
        self.assertEqual(vm.gcs_results_uri, "gs://spinsat-results/runs/20260322-085915")

    def test_the_vm_pulls_only_this_run_s_puzzles(self):
        vm = cloud_benchmark.CloudBenchmark(bucket="b")
        vm._ssh = mock.Mock()
        path = self.dir / "a.cnf"
        path.write_text("p cnf 1 1\n1 0\n")
        with mock.patch.object(cloud_benchmark.subprocess, "run", return_value=mock.Mock(returncode=0)):
            vm._upload_via_gcs([path])
        command = vm._ssh.call_args[0][0]
        self.assertIn("gs://b/instances/a.cnf", command)
        self.assertNotIn("*", command)


class CloudWorkerTest(unittest.TestCase):
    """Runs the real worker script on this machine with a stand-in solver."""

    SOLVER = """#!/bin/sh
echo 'c Parameters: strategy=Fixed(Euler), restart_mode=Cycling, zeta=1e-2, seed=42' >&2
echo 'c peak_xl_max: 1.0' >&2
echo 'c peak_xl_max: 2.0' >&2
echo 's SATISFIABLE'
"""

    def test_a_file_without_a_header_does_not_end_the_queue(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            script = (Path(__file__).parent / "cloud_worker.sh").read_text()
            script = script.replace("/tmp/", f"{folder}/").replace("\nsetup_cpu\n", "\n")
            (folder / "worker.sh").write_text(script)
            (folder / "solver").write_text(self.SOLVER)
            (folder / "solver").chmod(0o755)
            (folder / "cnf").mkdir()
            for name, text in (("a", "1 0\n"), ("b", "p cnf 1 1\n1 0\n"), ("c", "p  cnf 3 1\n1 0\n")):
                (folder / "cnf" / f"{name}.cnf").write_text(text)
            env = {**os.environ, "GCS_RESULTS_URI": ""}
            subprocess.run(
                ["bash", folder / "worker.sh", folder / "solver", folder / "cnf", "5", "1", folder / "out.json"],
                env=env, capture_output=True, check=False,
            )
            results = json.loads((folder / "out.json").read_text())
            self.assertEqual([r["instance"] for r in results], ["a.cnf", "b.cnf", "c.cnf"])
            self.assertEqual([r["spinsat"]["num_vars"] for r in results], [0, 1, 3])
            self.assertEqual(results[0]["spinsat"]["peak_xl_max"], 2.0)
            self.assertEqual((folder / "spinsat_status").read_text(), "completed\n")


class TraceTest(unittest.TestCase):
    def read(self, version, mode, memory, body):
        head = b"SPTR" + struct.pack("<BBIIB", version, mode, 9, 2, memory)
        if mode:
            head += struct.pack("<Q", 100)
        stream = io.BytesIO(head + body)
        return analyze_trace.read_trace(stream, analyze_trace.read_header(stream))

    def test_flips_memory_and_restarts(self):
        body = (
            struct.pack("<BdIB", 0, 5.0, 3, 1)
            + struct.pack("<Bd4d", 3, 6.0, 0.1, 0.2, 7.0, 8.0)
            + struct.pack("<Bdd", 2, 10.0, 0.0)
            + struct.pack("<BdIB", 0, 1.0, 8, 0)
        )
        flips, restarts, memory = self.read(2, 0, 1, body)
        self.assertEqual(flips.tolist(), [(5.0, 3, 1), (11.0, 8, 0)])
        self.assertEqual(restarts, [10.0])
        self.assertEqual([list(part) for part in memory[0][1:]], [[0.1, 0.2], [7.0, 8.0]])

    def test_old_snapshot_file_with_a_restart(self):
        marker = struct.pack("<dIB", float("nan"), 0xFFFFFFFF, 0xFF)
        body = struct.pack("<dBB", 5.0, 1, 1) + marker + struct.pack("<dBB", 1.0, 2, 0)
        shots, restarts, _ = self.read(1, 1, 0, body)
        self.assertEqual([(t, list(np_row)) for t, np_row in shots],
                         [(5.0, [1, 0, 0, 0, 0, 0, 0, 0, 1]), (6.0, [0, 1, 0, 0, 0, 0, 0, 0, 0])])
        self.assertEqual(restarts, [5.0])

    def test_old_file_with_memory_is_refused(self):
        with self.assertRaises(ValueError):
            self.read(1, 0, 1, b"\0" * 40)


if __name__ == "__main__":
    unittest.main()
