# Rust toolchain image for the code-cov-mcp dev stack. One image serves both
# compose roles — the `app` service (the HTTP MCP server) and the `tools`
# command container — so every container shares the same pinned toolchain.
FROM rust:1-alpine

# rust-toolchain.toml pins the `stable` channel with rustfmt and clippy.
# Bake the toolchain in so containers never download one at runtime.
RUN rustup toolchain install stable --profile minimal --component rustfmt,clippy \
    && rustup default stable

# cargo-watch drives the dev stack's watch-and-rebuild loop for the `app`
# service (see docker/entrypoint/rust.sh). It installs with a scratch
# CARGO_HOME and an explicit --root so the binary lands in /usr/local/bin —
# an image layer — instead of /usr/local/cargo, which the cargo-cache volume
# shadows at runtime.
RUN CARGO_HOME=/tmp/cargo-watch-home cargo install cargo-watch --locked --root /usr/local \
    && rm -rf /tmp/cargo-watch-home

WORKDIR /app
COPY docker/entrypoint/rust.sh /usr/local/bin/code-cov-rust
RUN chmod +x /usr/local/bin/code-cov-rust

# No CMD: with no arguments the entrypoint builds the workspace and serves
# the HTTP MCP server. The `tools` service overrides this with `idle`; any
# other argument runs as a one-off command.
ENTRYPOINT ["code-cov-rust"]