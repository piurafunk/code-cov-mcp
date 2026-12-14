use laravel::prelude::*;

pub fn routes(route: &mut Router) {
    route.get("/version", async || {
        Json(serde_json::json!({
            "laravel": laravel::VERSION,
            "server": env!("CARGO_PKG_VERSION"),
        }))
    });

    // The stateless Streamable HTTP MCP endpoint: one JSON-RPC frame per
    // POST body, one JSON response per POST.
    route
        .post("/mcp", crate::mcp::http::frame)
        .middleware(crate::mcp::http::json_body);

    // A static probe for container health checks: no report parsing, no
    // file I/O, so it answers even while the coverage report is missing.
    route.get("/health", async || {
        Json(serde_json::json!({
            "status": "ok",
            "name": "code-cov-mcp",
            "version": env!("CARGO_PKG_VERSION"),
        }))
    });

    route.fallback(async || laravel::abort(404));
}
