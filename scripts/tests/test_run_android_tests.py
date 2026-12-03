"""#300: scripts/run-android-tests.py runs the Android test executables in
Termux and fails CI unless every suite that matters ran and passed.

The executables come from scripts/android-test-build.sh, which lists them in a
manifest (suite TAB path relative to the repo root). The runner starts each one
in termux/termux-docker for the arch, reads libtest's `test result:` line, and
refuses a run that only looks green: a suite that crashed before printing a
result, an expected suite that is gone from the manifest or ran nothing, or a
total far below what the suites hold.

A fake `docker` stands in for the real one: it records its argv and prints the
canned libtest output of the executable it was asked to run.

Run: python3 -m unittest discover -s scripts/tests -v
Needs nothing but the checkout; no cargo, no docker, no network.
"""
import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
RUNNER = REPO / "scripts" / "run-android-tests.py"

EXPECTED = [
    "lib", "storage", "daemon", "services", "stress_handshake",
    "metric_labels", "bincode_upgrade_notice", "socket_bind_umask",
]
TRIPLE = "target/aarch64-linux-android/debug/deps"

FAKE_DOCKER = """#!/usr/bin/env python3
import json, os, sys
argv = sys.argv[1:]
with open(os.environ["FAKE_DOCKER_LOG"], "a") as log:
    log.write(json.dumps(argv) + "\\n")
outputs = json.load(open(os.environ["FAKE_DOCKER_OUTPUTS"]))
joined = " ".join(argv)
for name, (text, code) in outputs.items():
    if "/" + name in joined:
        sys.stdout.write(text)
        sys.exit(code)
sys.stderr.write("fake docker: no canned output for " + joined + "\\n")
sys.exit(125)
"""


def passed(count, ignored=0):
    """libtest's output for a suite where `count` tests passed."""
    lines = [f"running {count + ignored} tests"]
    lines += [f"test case_{i} ... ok" for i in range(count)]
    lines += [f"test slow_{i} ... ignored" for i in range(ignored)]
    lines.append(
        f"\ntest result: ok. {count} passed; 0 failed; {ignored} ignored; "
        "0 measured; 0 filtered out; finished in 0.50s\n"
    )
    return ("\n".join(lines), 0)


def failed(ok, names):
    """libtest's output for a suite where `names` failed after `ok` passed."""
    lines = [f"running {ok + len(names)} tests"]
    lines += [f"test case_{i} ... ok" for i in range(ok)]
    lines += [f"test {name} ... FAILED" for name in names]
    lines += ["", "failures:", ""]
    lines += [f"    {name}" for name in names]
    lines.append(
        f"\ntest result: FAILED. {ok} passed; {len(names)} failed; 0 ignored; "
        "0 measured; 0 filtered out; finished in 9.00s\n"
    )
    return ("\n".join(lines), 101)


def healthy():
    """Every expected suite green, with a total above the floor."""
    suites = {name: passed(5) for name in EXPECTED}
    suites["lib"] = passed(575)
    suites["services"] = passed(275)
    suites["storage"] = passed(169, ignored=1)
    return suites


class RunAndroidTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.docker = self.root / "docker"
        self.docker.write_text(FAKE_DOCKER)
        self.docker.chmod(self.docker.stat().st_mode | stat.S_IEXEC)
        self.log = self.root / "docker.log"

    def tearDown(self):
        self.tmp.cleanup()

    def run_suites(self, suites, *args, arch="aarch64"):
        """Writes a manifest and the canned outputs for `suites` (name ->
        (output, exit code)), then runs the runner with the fake docker."""
        manifest = self.root / "android-tests.tsv"
        outputs = {}
        rows = []
        for index, (suite, output) in enumerate(suites.items()):
            executable = f"{suite.replace(':', '_')}-{index:016x}"
            rows.append(f"{suite}\t{TRIPLE}/{executable}")
            outputs[executable] = output
        manifest.write_text("\n".join(rows) + "\n")
        canned = self.root / "outputs.json"
        canned.write_text(json.dumps(outputs))
        env = dict(os.environ, FAKE_DOCKER_LOG=str(self.log), FAKE_DOCKER_OUTPUTS=str(canned))
        return subprocess.run(
            [sys.executable, str(RUNNER), str(manifest), arch, "--docker", str(self.docker), *args],
            capture_output=True, text=True, check=False, env=env, cwd=REPO,
        )

    def calls(self):
        return [json.loads(line) for line in self.log.read_text().splitlines()]

    def assert_rejected(self, result, *needles):
        """Exit 1 by verdict, not by crash: an uncaught exception also exits 1."""
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode, 1, output)
        self.assertNotIn("Traceback", output)
        self.assertNotIn("android tests ok", output)
        for needle in needles:
            self.assertIn(needle, output)

    def test_every_suite_passing_is_ok(self):
        result = self.run_suites(healthy())
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode, 0, output)
        self.assertIn("android tests ok: 1044 passed in 8 suites", output)
        self.assertEqual(len(self.calls()), 8)

    def test_a_failed_suite_fails_naming_the_tests(self):
        suites = healthy()
        suites["services"] = failed(273, ["spool::one_upload", "media::send_media"])
        self.assert_rejected(
            self.run_suites(suites),
            "services: 2 failed", "spool::one_upload", "media::send_media",
        )

    def test_a_suite_without_a_result_fails(self):
        suites = healthy()
        suites["daemon"] = ("exec format error\n", 126)
        self.assert_rejected(self.run_suites(suites), "daemon: no test result (exit 126)")

    def test_an_expected_suite_missing_from_the_manifest_fails(self):
        suites = healthy()
        del suites["metric_labels"]
        self.assert_rejected(self.run_suites(suites), "metric_labels: not in the manifest")

    def test_an_expected_suite_that_ran_nothing_fails(self):
        suites = healthy()
        suites["socket_bind_umask"] = passed(0, ignored=1)
        self.assert_rejected(self.run_suites(suites), "socket_bind_umask: ran no test")

    def test_too_few_tests_in_total_fails(self):
        suites = {name: passed(5) for name in EXPECTED}
        self.assert_rejected(self.run_suites(suites), "40 passed", "at least 900")

    def test_a_suite_with_only_ignored_tests_is_fine(self):
        suites = healthy()
        suites["load_multi_account"] = passed(0, ignored=1)
        suites["bin:wamux"] = passed(0)
        result = self.run_suites(suites)
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode, 0, output)
        self.assertIn("android tests ok: 1044 passed in 10 suites", output)

    def test_the_container_runs_termux_with_sqlite_and_the_repo_mounted(self):
        dsn = "postgres://u:p@127.0.0.1:5999/db"
        result = self.run_suites(healthy(), "--database-url", dsn, arch="arm")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        calls = self.calls()
        self.assertEqual(len(calls), 8)
        for argv in calls:
            joined = " ".join(argv)
            self.assertEqual(argv[:2], ["run", "--rm"], joined)
            self.assertIn("termux/termux-docker:arm", argv)
            self.assertIn("seccomp=unconfined", joined)
            self.assertIn("WAMUX_TEST_ENGINE=sqlite", argv)
            self.assertIn(f"DATABASE_URL={dsn}", argv)
            self.assertIn(f"{REPO}:{REPO}:ro", argv)
            network = argv.index("--network")
            self.assertEqual(argv[network + 1], "host", joined)
            self.assertIn(f"{REPO}/{TRIPLE}/", argv[-1])

    def test_an_unknown_arch_is_a_usage_error(self):
        result = self.run_suites(healthy(), arch="x86_64")
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode, 2, output)
        self.assertNotIn("Traceback", output)
        self.assertIn("x86_64", output)
        self.assertFalse(self.log.exists(), "ran docker for an unknown arch")

    def test_a_missing_manifest_is_a_usage_error(self):
        missing = self.root / "nothing.tsv"
        result = subprocess.run(
            [sys.executable, str(RUNNER), str(missing), "aarch64", "--docker", str(self.docker)],
            capture_output=True, text=True, check=False, cwd=REPO,
        )
        output = result.stdout + result.stderr
        self.assertEqual(result.returncode, 2, output)
        self.assertNotIn("Traceback", output)
        self.assertIn(str(missing), output)


if __name__ == "__main__":
    unittest.main()
