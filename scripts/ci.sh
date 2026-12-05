#!/usr/bin/env bash
# wamux local CI: every quality gate in one unattended run. Exits non-zero on
# the first failing gate. GitHub Actions invokes THIS script rather than
# restating the stages in YAML, so there is exactly one definition of "green".
#
# Usage:
#   scripts/ci.sh                # fmt + clippy (default, stress & turso) + tests + fast stress tests
#   scripts/ci.sh --full         # also the #[ignore] scale tests (load, keepalive, M3)
#   scripts/ci.sh --no-postgres  # only the gates that need no database
#
# Env:
#   DATABASE_URL     (default postgres://wamux:wamux@localhost:5433/wamux)
#   STRESS_ACCOUNTS  M3 connection count in --full (default 199)
set -euo pipefail
cd "$(dirname "$0")/.."

DATABASE_URL="${DATABASE_URL:-postgres://wamux:wamux@localhost:5433/wamux}"
export DATABASE_URL
FULL=0
NO_POSTGRES=0
for arg in "$@"; do
  case "$arg" in
    --full) FULL=1 ;;
    --no-postgres) NO_POSTGRES=1 ;;
    *) echo "unknown flag: $arg (expected --full or --no-postgres)" >&2; exit 2 ;;
  esac
done
if [[ "$FULL" == 1 && "$NO_POSTGRES" == 1 ]]; then
  echo "ERROR: --full needs Postgres (the scale tests are database-backed)." >&2
  exit 2
fi

source "$(dirname "$0")/lib/test-filter.sh"

stage() { printf '\n\033[1m== %s ==\033[0m\n' "$*"; }

# Name-filtered gates pass vacuously if the filter matches zero tests (cargo
# exits 0 on "running 0 tests"), so a renamed/moved test would silently kill
# the gate forever. Assert tests actually ran.
must_run_pkg_tests() {
  local pkg="$1"; shift
  local out
  out=$(cargo test -p "$pkg" "$@" 2>&1) || { printf '%s\n' "$out"; return 1; }
  printf '%s\n' "$out"
  if grep -qE '^running 0 tests$' <<<"$out"; then
    echo "ERROR: gate ran 0 tests (renamed/moved?): cargo test -p $pkg $*" >&2
    return 1
  fi
}
must_run_tests() { must_run_pkg_tests wamux "$@"; }

# The test binaries of one feature set, compiled in a single cargo call so they
# build in parallel; the filtered calls that follow find them fresh and only
# run them. One call per binary compiled them one at a time (#233).
build_test_binaries() {
  stage "build test binaries ($*)"
  cargo test -p wamux --no-run "$@"
}
# The storage suites share one binary (`storage`), the service suites another
# (`services`); a suite is picked out of its binary by name with
# must_run_matching, "suite AND engine" as one regex (#235).
TURSO_STORAGE_SUITES=(--test storage --test bincode_upgrade_notice)
STRESS_SUITES=(--test stress_handshake --test services --test media_spool_rss)

# The Turso engine (#106) is behind the daemon's off-by-default `turso`
# feature, so its tests exist only in a `--features turso` build. Its storage
# cases name the engine (`turso_`, `turso_and_sqlite_`) and need no database;
# the unit tests are the `$N` rewrite, the DSN and the scheme dispatch.
turso_storage_cases() {
  must_run_tests --features turso --lib storage::
  must_run_matching --features turso --test storage -- \
    '^(storage_backend|bincode_upgrade|store_parity|existing_store|store_file_mode)::.*turso_'
  must_run_tests --features turso --test bincode_upgrade_notice turso_
  # #164: sealed columns on turso, and the whole parity suite with the key on.
  must_run_matching --features turso --test storage -- \
    '^(store_encryption|store_conversion|store_rotation)::.*turso_'
  WAMUX_TEST_ENCRYPT=1 must_run_matching --features turso --test storage -- '^store_parity::.*turso_'
  # #172: group commit on the real engine, under real concurrency.
  must_run_matching --features turso --test storage -- \
    '^(group_commit_turso|group_commit_turso_accounts)::.*turso_'
}

# wamux-tools (#64): the shared client, the env contract, the exit code, and
# the built binaries refusing a bad config. Every suite but inproc runs its
# daemon fixture on SQLite; inproc is Postgres-backed like the bins it serves.
TOOLS_NO_PG_SUITES=(--test live_env --test report --test delivery --test media_qr
  --test socket_client --test bin_contract --test runbook --test commit_bench
  --test logout_check)

# Fail fast with an actionable message if Postgres isn't reachable (tests need it).
# Parse host:port from any valid URL shape: strip the scheme, then optional
# userinfo, then the path; a portless URL implies Postgres' default 5432.
if [[ "$NO_POSTGRES" == 0 ]]; then
  pg_rest="${DATABASE_URL#*://}"; pg_rest="${pg_rest##*@}"
  pg_host_port="${pg_rest%%/*}"
  pg_host="${pg_host_port%%:*}"
  if [[ "$pg_host_port" == *:* ]]; then pg_port="${pg_host_port##*:}"; else pg_port=5432; fi
  if ! (exec 3<>"/dev/tcp/${pg_host}/${pg_port}") 2>/dev/null; then
    echo "ERROR: Postgres unreachable at ${pg_host}:${pg_port}." >&2
    echo "Start it with: docker run -d --name wamux-pg -e POSTGRES_USER=wamux \\" >&2
    echo "  -e POSTGRES_PASSWORD=wamux -e POSTGRES_DB=wamux -p 5433:5432 postgres:16" >&2
    echo "Or run the database-free subset: scripts/ci.sh --no-postgres" >&2
    exit 1
  fi
fi

stage "fmt --check"
cargo fmt --all --check

stage "clippy (default)"
cargo clippy --workspace --all-targets -- -D warnings

# The stress feature lives on two members: the mock in wamux, the stress_live
# probe in wamux-tools. Both are switched on so neither goes unlinted.
stage "clippy (--features stress)"
cargo clippy --workspace --all-targets --features wamux/stress,wamux-tools/stress -- -D warnings

# #106: the Turso family compiles only with its feature on; lint it too.
stage "clippy (--features turso)"
cargo clippy --workspace --all-targets --features wamux/turso,wamux-tools/turso -- -D warnings

stage "no duplicate gRPC/HTTP crates"
scripts/check-dup-deps.sh

stage "crate boundaries (daemon and wamux-proto)"
scripts/check-crate-deps.sh

# THIRD-PARTY-LICENSES.md ships in the image and the tarball, and the MIT and
# Apache-2.0 terms of the crates it lists require their notices to travel with
# the binary (#83). It went stale for every whatsapp-rust bump until this
# stage: regenerate from the shipped daemon's graph and fail on any drift.
# Needs no database, so both modes run it.
stage "third-party licenses"
out=$(python3 -m unittest discover -s scripts/tests -v 2>&1) || { printf '%s\n' "$out"; exit 1; }
printf '%s\n' "$out"
if ! grep -qE '^Ran [1-9][0-9]* tests? in ' <<<"$out"; then
  echo "ERROR: scripts/tests ran no tests" >&2
  exit 1
fi
scripts/check-third-party.sh

# #60: a store method no test calls is a hole the storage rewrite (#65) would cross
# with no net. Pure text check over the sources, so both modes run it.
stage "store method coverage"
scripts/check-store-coverage.py

# #93: a wacore trait default nobody classified is behavior the engines inherit
# unseen. A whatsapp-rust bump that adds one fails here until it is classified in
# the store defaults doc. Needs cargo (metadata, offline, host-filtered #140), not the database.
stage "store trait defaults"
scripts/check-store-defaults.py

# The library's GroupNotificationAction is non_exhaustive, so action_of needs a
# fallback arm and a variant added upstream compiles into it, reaching the edge
# as GroupUnknownAction. A bump that adds one fails here until it is mapped.
# Needs cargo (metadata, offline), not the database.
stage "group actions mapped"
scripts/check-group-actions.py

# #106: two engine families run the same statements, so they are written once
# in storage/statements/ and never inline in a family. Pure text check.
stage "store SQL written once"
scripts/check-store-sql-shared.py

# #114: a tonic::Status is built in one place, WamuxError's mapping in
# wamux-types; everywhere else returns a WamuxError. Pure text check.
stage "Status constructed in one place"
scripts/check-status-sites.py

# #115: the services convert a request once, at the boundary; domain/ and
# state/ take wamux-types types, never a generated pb:: input. Pure text check.
stage "no pb:: inputs in the domain"
scripts/check-domain-inputs.py

# #72 / #120: a field of the contract that carries a jid is the Jid message,
# never a bare string. Pure text check over proto/ (store blobs excluded).
stage "no string jid fields in the contract"
scripts/check-proto-jids.py

# #73 / #126: no Rust Debug output on the wire. The event mapping names every
# library value through an explicit match; only variant_name (the RawEvent
# catch-all) may derive a name from Debug. Pure text check.
stage "no Debug output in the event mapping"
scripts/check-wire-debug.py

# #74 / #135: no JSON on the wire. Every event is a typed message; the one
# serializer left is raw_event_of, the RawEvent catch-all for a library event
# wamux does not know. Pure text check.
stage "no JSON on the wire outside the catch-all"
scripts/check-wire-json.py

# #114: the named types and the error mapping. No database, so both modes run it.
stage "tests (wamux-types)"
must_run_pkg_tests wamux-types

# #280: the client snippet page (site/, published to GitHub Pages) is generated
# from site/schema.json, which proto_schema exports from the .proto files. A
# contract change that does not regenerate it fails here, and so does one the
# page's generators cannot render. Needs cargo and node, not the database.
stage "snippet page in step with the protos"
must_run_pkg_tests wamux-tools --test proto_schema
schema_now="$(mktemp)"
cargo run --quiet -p wamux-tools --bin proto_schema >"$schema_now"
if ! cmp -s "$schema_now" site/schema.json; then
  diff -u site/schema.json "$schema_now" | head -n 40 || true
  rm -f "$schema_now"
  echo "ERROR: site/schema.json is behind the protos. Regenerate it with:" >&2
  echo "  cargo run -p wamux-tools --bin proto_schema > site/schema.json" >&2
  exit 1
fi
rm -f "$schema_now"
node scripts/check-snippet-page.js
node --test site/tests/form.test.js site/tests/guide.test.js

# #67: a sleep in a test is a synchronization bug unless it says why it is not
# one. Pure text check over the sources, so both modes run it.
stage "test sleeps are marked"
scripts/check-test-sleeps.py

# #85: a comment states the reason, not the review that asked for the code. Pure
# text check over the sources, so both modes run it.
stage "no review provenance in comments"
scripts/check-comment-provenance.py

# #280: the code-style rules that had no check, and rotted. Every Rust file is
# under 500 lines and no fn, mod or macro is named handle, process, data, util
# or manager; each script names its exceptions with a reason. The function
# ceiling is clippy's too_many_lines, run by the clippy stages above. Pure text
# checks, so both modes run them.
stage "code style: file size and banned names"
scripts/check-file-size.py
scripts/check-banned-names.py

# #81: the docs described a daemon that no longer existed; a deleted file or a
# renamed heading must fail here, not in a reader. Pure text check.
stage "doc links"
scripts/check-doc-links.py

# #82: docs and comments are written in English; a new Portuguese document or
# comment fails here, not in a reader. Pure text check.
stage "docs and comments in English"
scripts/check-doc-language.py

# #78: the release pipeline builds from fixed inputs (actions by SHA, FROM by
# digest, cargo --locked) and the image waits for the release. Pure text check.
stage "release pins"
scripts/check-release-pins.py

# #237: rust-cache hashes every installed toolchain into its key, so a job that
# caches before dropping the runner's preinstalled stable gets a key the image
# moves. Pure text check.
stage "rust cache key"
scripts/check-rust-cache.py

# #68: an RPC of GroupService no socket test calls is an RPC nobody pinned. The
# count (21) makes a new RPC fail here until it gets a test. Pure text check.
stage "GroupService RPC coverage"
scripts/check-service-coverage.py GroupService crates/wamux/tests/services/group_service 25

# #69: same net under MediaService, whose one RPC is DownloadMedia.
stage "MediaService RPC coverage"
scripts/check-service-coverage.py MediaService crates/wamux/tests/services/media_service.rs 1

# #70: same net under NewsletterService (10 RPCs).
stage "NewsletterService RPC coverage"
scripts/check-service-coverage.py NewsletterService crates/wamux/tests/services/newsletter_service 10

# #71: same net under MessagingService (25 RPCs).
stage "MessagingService RPC coverage"
scripts/check-service-coverage.py MessagingService crates/wamux/tests/services/messaging_service 25

# #197: same net under ContactService (15 RPCs). Its older RPCs are also tested
# in grpc_server and group_service; this suite calls every one of them.
stage "ContactService RPC coverage"
scripts/check-service-coverage.py ContactService crates/wamux/tests/services/contact_service 16

# #200: same net under CallService (4 RPCs: RejectCall, and the three of
# answered calls, #304, whose suite is call_media/).
stage "CallService RPC coverage"
scripts/check-service-coverage.py CallService crates/wamux/tests/services 4

if [[ "$NO_POSTGRES" == 1 ]]; then
  # The database-free subset. NOT the whole suite with a flag: storage_backend
  # deliberately keeps Postgres-backed cases (engine parity is only provable
  # with both engines present), and the stress suite is database-backed too.
  # Those are the full run's job; this one exists for fast PR feedback and for
  # a machine with no container runtime.
  build_test_binaries --lib --test daemon --test socket_bind_umask --test storage \
    --test bincode_upgrade_notice

  stage "no-postgres: unit tests"
  must_run_tests --lib

  stage "no-postgres: service suites (sqlite engine)"
  WAMUX_TEST_ENGINE=sqlite must_run_matching --test daemon -- \
    '^(grpc_server|event_subscription|reflection|peer_allowlist)::'

  # #77: the socket bind suites touch no database at all.
  stage "no-postgres: socket bind"
  must_run_matching --test daemon -- '^socket_bind::'
  must_run_tests --test socket_bind_umask

  stage "no-postgres: sqlite-only storage cases"
  must_run_matching --test storage -- \
    '^(storage_backend|bincode_upgrade|store_parity)::.*sqlite_'
  must_run_tests --test bincode_upgrade_notice sqlite_
  # #164: encryption at rest, and the parity suite again with the key on.
  must_run_matching --test storage -- \
    '^(store_encryption|store_conversion|store_rotation)::.*sqlite_'
  must_run_matching --test storage -- '^store_cli::'
  WAMUX_TEST_ENCRYPT=1 must_run_matching --test storage -- '^store_parity::.*sqlite_'
  # #65: a store the pre-unification code wrote, opened on the unified SQL.
  must_run_matching --test storage -- '^existing_store::.*sqlite_'
  # #173: group commit on the sqlx SQLite engine, under real concurrency.
  must_run_matching --test storage -- '^group_commit_sqlite::.*sqlite_'
  must_run_matching --test storage -- '^sqlite_temp_store::'

  build_test_binaries --features turso --lib "${TURSO_STORAGE_SUITES[@]}" --test daemon
  stage "no-postgres: turso engine (storage cases and service suites)"
  turso_storage_cases
  WAMUX_TEST_ENGINE=turso must_run_matching --features turso --test daemon -- \
    '^(grpc_server|event_subscription|reflection)::'

  stage "no-postgres: wamux-tools (sqlite daemon fixture)"
  must_run_pkg_tests wamux-tools "${TOOLS_NO_PG_SUITES[@]}"

  # #229: the scratch image has no temp dir, and a host always has one, so only
  # a container with /tmp masked can prove the pairing batch needs none. Linux
  # only: the script skips itself on macOS.
  stage "no-postgres: sqlite without a temp dir"
  bash scripts/check-sqlite-no-tmp.sh

  # #229: only the built image proves /tmp ships 1777 (a COPY can reset the
  # mode). Linux only: the script skips itself elsewhere.
  stage "no-postgres: image tmp mode"
  bash scripts/check-image-tmp.sh

  stage "CI PASSED (no-postgres subset)"
  exit 0
fi

# #67: remember what the shared database holds before any test touches it, so
# the last stage can prove the run left nothing behind. Not "the table is
# empty": the database is also the dev one and may hold rows of its own.
ACCOUNT_SNAPSHOT="$(mktemp)"
export WAMUX_ACCOUNT_SNAPSHOT="$ACCOUNT_SNAPSHOT"
trap 'rm -f "$ACCOUNT_SNAPSHOT"' EXIT
build_test_binaries
stage "account snapshot (before the first database test)"
must_run_tests --test account_leftovers -- --ignored --exact snapshot_accounts_before_the_run

# The root manifest is virtual with default-members = wamux, so a bare `cargo
# test` would only test the daemon. The daemon's stages say `-p wamux` and the
# tools' stage says `-p wamux-tools` (#64); wamux-proto has no tests and is
# still compiled by the clippy --workspace stages above.
stage "tests (unit + integration, postgres engine)"
cargo test -p wamux

# Same suite, SQLite engine. The service-level suites honor WAMUX_TEST_ENGINE,
# so this re-runs them against the other backend. Convention (#67): a test that
# names its engine in its own name (prefix `postgres_`, `sqlite_` or
# `both_engines_`) builds that engine itself, so it already ran in the pass
# above, with both engines available, and is skipped here. `--skip` matches
# substrings, so no other test may contain those fragments in its name (the
# gate for #67 checks the skip removes exactly the prefixed tests).
stage "tests (sqlite engine)"
WAMUX_TEST_ENGINE=sqlite cargo test -p wamux -- --skip postgres_ --skip sqlite_ --skip both_engines_

# Same suite, Turso engine (#106), in a `--features turso` build. The tests
# that name an engine are skipped as above, `turso_` included: those are the
# storage cases, run by name right before.
build_test_binaries --features turso
stage "tests (turso engine)"
turso_storage_cases
WAMUX_TEST_ENGINE=turso cargo test -p wamux --features turso -- --skip postgres_ \
  --skip sqlite_ --skip both_engines_ --skip turso_

stage "tests (wamux-tools)"
must_run_pkg_tests wamux-tools --test '*'

# Every stress stage runs on both engines (#67): the registry under test is
# built from WAMUX_TEST_ENGINE, the mock stays the same.
build_test_binaries --features stress "${STRESS_SUITES[@]}"
stage "stress tests (fast: M1/M2a/M2b)"
cargo test -p wamux --features stress --test stress_handshake
WAMUX_TEST_ENGINE=sqlite cargo test -p wamux --features stress --test stress_handshake

# The service suites, one binary (#235), through the socket against the mock:
# channel metadata, history and poll vote (#56, #26, #70), GroupService (#68),
# ContactService (#197), CallService (#200), logout (#205), MediaService (#69)
# and MessagingService (#71).
stage "stress tests (service suites)"
must_run_tests --features stress --test services
WAMUX_TEST_ENGINE=sqlite must_run_tests --features stress --test services

# The media spool's memory gate (#79): 64 MiB sent and downloaded must grow the
# process's peak RSS by under 24 MiB. A test binary of its own, because VmHWM
# belongs to the process; one engine is enough, the spool does not touch storage.
stage "stress tests (media spool RSS)"
must_run_tests --features stress --test media_spool_rss

# The store file is a secret (#75): the real daemon creates it 0600 under a
# permissive umask and warns about a loose one. No database, no account.
stage "store file mode"
must_run_matching --test storage -- '^store_file_mode::.*sqlite_'

# #229: the scratch image has no temp dir, and a host always has one, so only a
# container with /tmp masked can prove SQLite needs none. Linux only: the script
# skips itself on macOS.
stage "sqlite without a temp dir"
bash scripts/check-sqlite-no-tmp.sh

# #229: only the built image proves /tmp ships 1777 (a COPY can reset the mode).
# Linux only: the script skips itself elsewhere.
stage "image tmp mode"
bash scripts/check-image-tmp.sh

# Encryption at rest (#164): every sealed column on each engine (Postgres in a
# throwaway database), and the whole sqlite parity suite with the key on. The
# raw byte-parity tests skip when the key is on: sealed blobs differ by nonce.
stage "store encryption"
must_run_matching --test storage -- '^store_encryption::'
# Turning a key on over a store with accounts, resuming, and `wamux store decrypt` (#165).
must_run_matching --test storage -- '^(store_conversion|store_cli)::'
must_run_matching --test storage -- \
  '^existing_store::sqlite_store_written_before_unification_is_converted'
WAMUX_TEST_ENCRYPT=1 must_run_matching --test storage -- '^store_parity::.*sqlite_'

if [[ "$FULL" == 1 ]]; then
  stage "FULL: load test (HOL blocking + gap)"
  must_run_tests --test load_multi_account -- --ignored
  WAMUX_TEST_ENGINE=sqlite must_run_tests --test load_multi_account -- --ignored

  stage "FULL: keepalive longevity (~25s)"
  must_run_tests --features stress --test stress_handshake \
    connection_survives_keepalive_window -- --ignored

  stage "FULL: M3 scale (${STRESS_ACCOUNTS:-199} clients vs mock)"
  must_run_tests --features stress --test stress_handshake \
    connect_many_clients_against_mock -- --ignored
  WAMUX_TEST_ENGINE=sqlite must_run_tests --features stress --test stress_handshake \
    connect_many_clients_against_mock -- --ignored
fi

# #67: last, so it sees everything the run created. Fails on any account or
# throwaway database that did not exist when the snapshot was taken.
stage "no account outlives the run"
must_run_tests --test account_leftovers -- --ignored --exact no_account_outlives_the_run

if [[ "$FULL" == 1 ]]; then stage "CI PASSED (full)"; else stage "CI PASSED"; fi
