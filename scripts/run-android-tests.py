#!/usr/bin/env python3
"""#300: run the Android test executables in Termux and judge the run.

Usage: scripts/run-android-tests.py <manifest> <aarch64|arm> [--docker CMD] [--database-url URL]

The manifest comes from scripts/android-test-build.sh: one row per test
executable, suite TAB path relative to the repo root. Each one runs in
termux/termux-docker:<arch>, with the checkout mounted read-only at its own
path (the tests compiled that path in, see android-test-build.sh).

Why: a test job that only checks exit codes passes a suite that crashed before
printing anything, or one that silently shrank. Only Android showed #296 and
#297, and this job would have caught both. Rules, each one a failure (exit 1):

  - a suite prints no libtest `test result:` line: "<suite>: no test result"
  - a suite reports failures: "<suite>: M failed: <names>"
  - an expected suite (EXPECTED_SUITES) is not in the manifest, or passed no
    test: a missing or empty suite is how coverage drops without a red check
  - fewer than MIN_PASSED tests passed in total

Other suites that pass nothing (only #[ignore] tests) are fine. A bad arch or
a missing manifest is a usage error (exit 2) before anything runs. Stdlib only.
"""
import argparse
import re
import subprocess
import sys
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
ARCHES = ("aarch64", "arm")
EXPECTED_SUITES = (
    "lib", "storage", "daemon", "services", "stress_handshake",
    "metric_labels", "bincode_upgrade_notice", "socket_bind_umask",
)
# The suites hold about 1040 tests on Android; the floor is below that so a
# few removals pass but a suite that stopped being built does not.
MIN_PASSED = 900
TAIL_LINES = 40

RESULT_LINE = re.compile(r"^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed", re.M)
FAILED_TEST = re.compile(r"^test (\S+) \.\.\. FAILED$", re.M)


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(prog="run-android-tests.py")
    parser.add_argument("manifest", type=Path)
    parser.add_argument("arch")
    parser.add_argument("--docker", default="docker")
    parser.add_argument("--database-url", default="postgres://wamux:wamux@127.0.0.1:5433/wamux")
    return parser.parse_args(argv)


def read_manifest(manifest: Path) -> list[tuple[str, str]]:
    """(suite, path) rows; blank lines are skipped."""
    rows = [line.partition("\t") for line in manifest.read_text().splitlines() if line.strip()]
    return [(suite, path) for suite, _, path in rows if path]


def docker_argv(docker: str, arch: str, database_url: str, path: str) -> list[str]:
    # host network: the Postgres service container publishes on the runner's
    # localhost. seccomp=unconfined: Docker's default profile kills 32-bit
    # bionic at startup (personality(0xffffffff)).
    return [
        docker, "run", "--rm", "--network", "host",
        "--security-opt", "seccomp=unconfined",
        "-e", "WAMUX_TEST_ENGINE=sqlite", "-e", f"DATABASE_URL={database_url}",
        "-v", f"{REPO}:{REPO}:ro", f"termux/termux-docker:{arch}",
        "bash", "-c", f"cd $TMPDIR && {REPO}/{path}",
    ]


def run_suite(argv: list[str]) -> tuple[int, str, float]:
    started = time.monotonic()
    done = subprocess.run(argv, capture_output=True, text=True, check=False)
    return done.returncode, done.stdout + done.stderr, time.monotonic() - started


def judge_suite(suite: str, code: int, output: str) -> tuple[int, str | None]:
    """(tests passed, failure message or None) for one suite's output."""
    results = RESULT_LINE.findall(output)
    if not results:
        return 0, f"{suite}: no test result (exit {code})"
    passed, failed = (int(n) for n in results[-1])
    if failed:
        names = ", ".join(FAILED_TEST.findall(output))
        return passed, f"{suite}: {failed} failed: {names}"
    return passed, None


def tail(output: str) -> str:
    return "\n".join(output.splitlines()[-TAIL_LINES:])


def check_expected(counts: dict[str, int], in_manifest: set[str]) -> list[str]:
    problems = []
    for suite in EXPECTED_SUITES:
        if suite not in in_manifest:
            problems.append(f"{suite}: not in the manifest")
        elif counts.get(suite, 0) == 0:
            problems.append(f"{suite}: ran no test")
    return problems


def run_all(args: argparse.Namespace, rows: list[tuple[str, str]]) -> int:
    counts: dict[str, int] = {}
    problems: list[str] = []
    for suite, path in rows:
        code, output, seconds = run_suite(docker_argv(args.docker, args.arch, args.database_url, path))
        passed, problem = judge_suite(suite, code, output)
        counts[suite] = counts.get(suite, 0) + passed
        # flush: the CI log shows each suite as it ends, not all at the exit.
        print(f"{suite}: {passed} passed in {seconds:.0f}s", flush=True)
        if problem:
            problems.append(problem)
            print(tail(output), flush=True)
    problems += check_expected(counts, {suite for suite, _ in rows})
    return report(problems, sum(counts.values()), len(rows))


def report(problems: list[str], total: int, suites: int) -> int:
    if total < MIN_PASSED:
        problems.append(f"only {total} passed, expected at least {MIN_PASSED}")
    for problem in problems:
        print(f"FAIL {problem}", file=sys.stderr)
    if problems:
        return 1
    print(f"android tests ok: {total} passed in {suites} suites")
    return 0


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    if args.arch not in ARCHES:
        print(f"unknown arch '{args.arch}': expected one of {', '.join(ARCHES)}", file=sys.stderr)
        return 2
    if not args.manifest.is_file():
        print(f"manifest not found: {args.manifest}", file=sys.stderr)
        return 2
    return run_all(args, read_manifest(args.manifest))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
