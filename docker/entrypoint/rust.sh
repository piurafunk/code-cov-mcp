#!/bin/sh
# Build the workspace, then run the HTTP MCP server — or whatever you asked
# for.
#
# Modes, decided by the first argument:
#
#   idle            stay up for `docker compose exec tools ...` (the
#                   `tools` service). Compiles nothing at startup.
#   <command>...    run any command in the workspace (cargo test, cargo
#                   clippy, the binary itself, ...) and exit with its code.
#   (nothing)       build, then serve HTTP on 0.0.0.0:8000.
#
# WATCH=true (set by the `app` compose service) turns the container into a
# dev watcher: cargo-watch rebuilds on every source change and restarts the
# server, and a compile failure prints the errors and waits for the next
# change — the container never exits and never restarts into the same broken
# state. Fix the code and the next rebuild recovers; nothing needs a manual
# restart. Without WATCH a compile failure exits the container, and compose
# runs every service with restart: "no", so nothing loops on a broken build.
set -eu

cd /app

# The HTTP MCP server. SERVER_HOST/SERVER_PORT override the bind address;
# the defaults reach the host through compose's published port.
serve() {
    exec ./target/debug/code-cov-mcp serve --host "${SERVER_HOST:-0.0.0.0}" --port "${SERVER_PORT:-8000}"
}

# The `tools` service passes `idle` to stay up for `docker compose exec`.
if [ "${1:-}" = "idle" ]; then
    exec sleep infinity
fi

# cargo-watch re-enters the entrypoint here after each rebuild; by then the
# up-front build has run and the workspace is warm.
if [ "${1:-}" = "__run" ]; then
    serve
fi

# cargo-watch's watched inputs: the Rust build only, so docs and examples
# don't restart the server.
watch_inputs="-w crates -w Cargo.toml -w Cargo.lock -w rust-toolchain.toml"

if [ "${WATCH:-false}" = "true" ]; then
    # Warm the workspace up front, but a broken first build must not kill
    # the container — the watch shell reports the same errors, then waits.
    # cargo-watch runs in shell mode so the re-run re-enters this entrypoint
    # as `code-cov-rust __run` instead of a nonexistent cargo subcommand.
    cargo build || echo "Build failed — fix the errors above; cargo-watch rebuilds on the next change." >&2
    exec cargo watch $watch_inputs -s "cargo build && code-cov-rust __run"
fi

# Any other command runs as-is.
if [ "$#" -gt 0 ]; then
    exec "$@"
fi

cargo build
serve