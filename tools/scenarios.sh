#!/usr/bin/env bash
# Runs the cucumber scenarios of calando-core and prints only what failed or was skipped,
# with its feature, rule and scenario, then the summary. Extra arguments go to cucumber,
# for example: tools/scenarios.sh --name "thumbnail"
# If no summary appears (the build failed), the last 60 lines are printed instead.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export CARGO_HOME="${CARGO_HOME:-$ROOT/.cargo-home}"

LOG="$(mktemp)"
trap 'rm -f "$LOG"' EXIT

cargo test --quiet -p calando-core --test scenarios -- --color never "$@" >"$LOG" 2>&1
status=$?

if ! grep -q '^\[Summary\]' "$LOG"; then
    tail -n 60 "$LOG"
    exit "$status"
fi

# A step line is marked ✔ (passed), ✘ (failed) or ? (skipped). After a ✘ or ? line, every
# line indented deeper belongs to it (the error, a table, a doc string) and is printed too.
awk '
    function indent(s) { match(s, /^ */); return RLENGTH }
    /^\[Summary\]/ { summary = 1 }
    summary { print; next }
    /^ *Feature:/  { feature = $0; rule = ""; scenario = ""; next }
    /^ *Rule:/     { rule = $0; scenario = ""; next }
    /^ *(Scenario|Example|Scenario Outline):/ { scenario = $0; shown = 0; next }
    {
        if (open && indent($0) > depth) { print; next }
        open = 0
        if ($0 ~ /^ *(✘|\?) /) {
            if (!shown) {
                if (feature != printed_feature) { print feature; printed_feature = feature }
                if (rule != "") print rule
                print scenario
                shown = 1
            }
            print
            open = 1
            depth = indent($0)
        }
    }
' "$LOG"

exit "$status"
