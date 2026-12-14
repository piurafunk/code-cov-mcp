# code-cov-mcp

An MCP server that answers targeted code-coverage questions from coverage
reports already on disk — Clover XML or LCOV — so your coding agent can find
what to test without drowning in report files.

It is parse-only by design: it never runs your test suite and never writes
anything. The four tools start cheap (`check_coverage` answers one line) and
only return per-line detail when you ask for it (`get_uncovered`), keeping
responses small enough that an agent can call them repeatedly without
blowing its context window.

Built in Rust on [laravel-rust](https://crates.io/crates/laravel-rust).

## The tools

| Tool | Answers | Returns per-line data? |
|---|---|---|
| `coverage_summary` | "How covered is this project overall?" — totals plus the least-covered files | No |
| `priority_targets` | "Where does testing effort pay off most?" — files ranked by uncovered statements | No |
| `get_uncovered` | "What exactly is uncovered in `src/Foo.php`?" — compressed ranges plus source snippets | Yes, one file |
| `check_coverage` | "Is line 42 covered?" — one line's status: covered, uncovered, or not instrumented | One line |

Full contracts — arguments, response shapes, error behavior — live in
[`docs/mcp-tools.md`](docs/mcp-tools.md), which a test keeps identical to
what the server advertises.

## Finding the report

The server reads one report per installation, resolved in this order:

1. **Explicit**: `CODE_COV_REPORT` names a file (absolute, or relative to
   the project root).
2. **Auto-detected**: the first candidate below the project root, in
   priority order: `coverage/clover.xml`, `clover.xml`,
   `coverage/lcov.info`, `lcov.info`, `coverage.xml`.

Format is sniffed from content, not extension. Paths in the report (which
may be absolute or Windows-style) normalize against the project root, so
`src/Foo.php` resolves no matter where the report was generated.

## Configuration

All environment variables; unparsable values fall back to defaults with a
warning on stderr (stdout carries MCP frames only).

| Variable | Default | Meaning |
|---|---|---|
| `CODE_COV_ROOT` | working directory | Project root recorded paths resolve against |
| `CODE_COV_REPORT` | *(auto-detect)* | The coverage report to read |
| `CODE_COV_MAX_LISTED_FILES` | `10` | List length for `coverage_summary` / `priority_targets`; hard cap 50 |
| `CODE_COV_SNIPPET_BUDGET` | `300` | Total source-snippet lines one `get_uncovered` response may carry |

## Transports

- **HTTP**: `code-cov-mcp serve` serves JSON-RPC at `POST /api/mcp`
  (plus `GET /api/version` and `GET /api/health`; `GET /up` is a bare
  container health probe).
- **stdio**: `code-cov-mcp mcp:stdio` speaks MCP over stdin/stdout, one
  JSON frame per line.

## Try it with Docker

No Rust toolchain required on the host — everything runs in containers.

```sh
docker compose up -d --build
```

That builds the workspace once and serves the HTTP MCP server on
<http://localhost:8000>, pointed at a demo report
(`example/coverage/clover.xml`). It watches the sources and rebuilds on
change. Ask it something:

```sh
curl -s localhost:8000/api/mcp \
  -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call",
       "params":{"name":"coverage_summary","arguments":{}}}'
```

Run tests, clippy, or anything else in the `tools` container:

```sh
docker compose exec tools cargo test --workspace
docker compose exec tools cargo clippy --workspace --all-targets -- -D warnings
```

Or skip compose and drive the image directly:

```sh
docker build -f docker/rust.Dockerfile -t code-cov-mcp .
docker run --rm -it -v "$PWD":/app code-cov-mcp cargo test --workspace
```

## Wire it into an MCP client

Any client that speaks MCP works. A typical stdio configuration (the command
runs the server in Docker, so the host stays toolchain-free):

```json
{
  "mcpServers": {
    "code-cov": {
      "command": "docker",
      "args": [
        "run", "--rm", "-i",
        "-v /absolute/path/to/your/project:/app",
        "-w", "/app",
        "code-cov-mcp",
        "target/debug/code-cov-mcp", "mcp:stdio"
      ]
    }
  }
}
```

…or against the running HTTP server:

```json
{
  "mcpServers": {
    "code-cov": {
      "url": "http://localhost:8000/api/mcp"
    }
  }
}
```

Mount your project at `/app` (as above) or set `CODE_COV_ROOT`/
`CODE_COV_REPORT` to point the server at the right report; both absolute and
root-relative report paths work.

## Development in Docker

The stack (see `compose.yaml` and `docker/`):

- **`app`** — builds the workspace and serves HTTP on port 8000 with
  `WATCH=true`: every source change recompiles and restarts the server; a
  broken build prints errors and waits for your fix instead of crash-looping.
- **`tools`** — an idle container over the same workspace for one-off
  commands: `docker compose exec tools cargo fmt`, `... cargo test`, etc.

Both share one cargo-cache volume (registry + build cache) and the checkout
via bind mount, so the first build pays for itself immediately. Nothing
restart-loops: compose runs every service with `restart: "no"`.

Layout:

```
crates/core     parse-only coverage library: Clover + LCOV parsers,
                path normalization, range compression — no I/O policy, no MCP
crates/server   the MCP server: JSON-RPC handler, the four tools, stdio and
                HTTP transports, configuration
example/        a demo Clover report for the Docker stack
docs/           the MCP tool reference
```

## CI and releases

GitHub Actions runs `cargo fmt --check`, `cargo clippy -- -D warnings`, and
`cargo test --workspace` (`.github/workflows/ci.yml`).

Pushing a `v*` tag that is on the default branch triggers
`.github/workflows/release.yml`: it builds the binary for Linux and Windows
across x64, ARM64, and x32, packages each target with a SHA-256 checksum,
and publishes everything to a GitHub Release with generated notes listing
the merged pull requests.

## License

MIT — see [LICENSE](LICENSE).