#!/usr/bin/env bash
# Project gate configuration (trusted; see config.example.sh).
# shellcheck disable=SC2034,SC2154
agentic_gate_command() {
    case "$1" in
        agentic) cmd=(env '--default-signal=INT,QUIT' bash "$here/tests/run.sh") ;;
        fmt) cmd=(cargo fmt --all -- --check) ;;
        # The site builds for wasm32; the server natively.
        lint) cmd=(bash -c 'cargo clippy -p ktpm-visualizer --all-targets --target wasm32-unknown-unknown -- -D warnings && cargo clippy -p ktpm-server --all-targets -- -D warnings') ;;
        test) cmd=(cargo test --workspace) ;;
        build) cmd=(dx build --platform web --release) ;;
        browser) cmd=(bash "$here/../../tests/browser/run.sh") ;;
        docker) cmd=(bash "$here/../../tests/docker/smoke.sh") ;;
        *) return 1 ;;
    esac
}
AGENTIC_TIMEOUT_BUILD=${AGENTIC_TIMEOUT_BUILD:-20m}
AGENTIC_TIMEOUT_BROWSER=${AGENTIC_TIMEOUT_BROWSER:-25m}
# A cold build compiles dioxus-cli and every dependency.
AGENTIC_TIMEOUT_DOCKER=${AGENTIC_TIMEOUT_DOCKER:-60m}
AGENTIC_TIMEOUT_LINT=${AGENTIC_TIMEOUT_LINT:-10m}
AGENTIC_TIMEOUT_TEST=${AGENTIC_TIMEOUT_TEST:-10m}
AGENTIC_REMOTE=${AGENTIC_REMOTE:-origin}
# Independent reviewer: Brooke, re-triggered with /prrb.
AGENTIC_REVIEWER=${AGENTIC_REVIEWER:-brooke-reviews[bot]}
AGENTIC_RETRIGGER=${AGENTIC_RETRIGGER:-/prrb}
AGENTIC_WATCHDOG_ACTIVITY_PATTERN="^(cargo(-[^ ]*)?|rustc|dx|docker)$"
