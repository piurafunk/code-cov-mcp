//! The STDIO serve loop: newline-delimited JSON-RPC over the streams.
//!
//! ## Stdout discipline
//!
//! stdout carries MCP frames and nothing else. Every response is a single
//! line of JSON followed by a newline, flushed immediately. Diagnostics —
//! configuration warnings, transport errors — go to stderr, because a
//! stray byte on stdout corrupts the protocol for the client.
//!
//! The loop ends when stdin reaches EOF: the client closed the pipe, and
//! there is nothing left to serve.

use std::io::{BufRead, Write};

use crate::config::Config;
use crate::mcp::handler::handle_frame;

/// Serve MCP frames from `stdin` to `stdout` until the input ends.
///
/// Both streams are injectable so tests can drive the loop with pipes
/// instead of the process's real ones.
pub fn serve<R: BufRead, W: Write>(
    stdin: R,
    mut stdout: W,
    config: &Config,
) -> std::io::Result<()> {
    for line in stdin.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }

        if let Some(response) = handle_frame(&line, config) {
            // A frame that cannot serialize is a bug, not a client error;
            // report it on stderr and keep serving.
            match serde_json::to_string(&response) {
                Ok(mut frame) => {
                    frame.push('\n');
                    if let Err(error) = stdout
                        .write_all(frame.as_bytes())
                        .and_then(|()| stdout.flush())
                    {
                        eprintln!("could not write the MCP response: {error}");
                        return Err(error);
                    }
                }
                Err(error) => eprintln!("could not serialize the MCP response: {error}"),
            }
        }
    }

    Ok(())
}

/// Serve over the process's real stdin and stdout.
pub fn serve_process(config: &Config) -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    serve(stdin.lock(), stdout.lock(), config)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::serve;
    use crate::config::{Config, REPORT_ENV, ROOT_ENV};

    #[test]
    fn every_response_is_one_newline_terminated_frame() {
        let input = Cursor::new(concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n",
            "\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        ));
        let mut output = Vec::new();

        serve(
            input,
            &mut output,
            &Config::from_lookup(|name| match name {
                ROOT_ENV => Some("/tmp".to_string()),
                REPORT_ENV => Some("missing.xml".to_string()),
                _ => None,
            }),
        )
        .unwrap();

        let text = String::from_utf8(output).unwrap();
        assert!(text.ends_with('\n'));
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 2);

        let ping: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(ping["id"], serde_json::json!(1));
        assert_eq!(ping["result"], serde_json::json!({}));

        let list: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(list["id"], serde_json::json!(2));
        assert_eq!(list["result"]["tools"][0]["name"], "coverage_summary");
    }
}
