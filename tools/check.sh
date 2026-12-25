#!/usr/bin/env bash
# Runs every check on the Calando workspace and prints one PASS/FAIL line each.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
# The Claude Code sandbox cannot write ~/.cargo, so the Cargo cache lives in the project.
export CARGO_HOME="${CARGO_HOME:-$ROOT/.cargo-home}"
export PATH="$CARGO_HOME/bin:$PATH"

LOG="$(mktemp)"
trap 'rm -f "$LOG"' EXIT
failed=0

run() {
    local name="$1"
    shift
    if "$@" >"$LOG" 2>&1; then
        echo "PASS  $name"
    else
        echo "FAIL  $name"
        sed 's/^/      /' "$LOG"
        failed=1
    fi
}

run "format" cargo fmt --all --check
run "clippy" cargo clippy --workspace --all-targets --quiet -- -D warnings
run "tests" cargo test --workspace --quiet
# Without test targets the test-internals feature is off: fails if the desktop reaches into the core.
run "boundary" cargo clippy --quiet -p calando-core -p calando-desktop -- -D warnings
run "deny" cargo deny --log-level error check
run "audit" cargo audit --quiet

exit "$failed"
