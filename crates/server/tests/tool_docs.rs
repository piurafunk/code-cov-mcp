//! The documented tool contracts and the advertised ones must agree.
//!
//! `docs/mcp-tools.md` fences each contract in a ```json block. This test
//! extracts those fences and asserts they equal the definitions
//! `tools/list` serves, so documentation drift fails the build.

use serde_json::Value;

/// Pull every ```json fenced block out of the markdown, in document order.
fn json_fences(markdown: &str) -> Vec<String> {
    let mut fences = Vec::new();
    let mut current: Option<String> = None;

    for line in markdown.lines() {
        if let Some(buffer) = &mut current {
            if line.trim_end() == "```" {
                fences.push(current.take().unwrap());
            } else {
                buffer.push_str(line);
                buffer.push('\n');
            }
            continue;
        }

        if line.trim_start() == "```json" {
            current = Some(String::new());
        }
    }

    fences
}

#[test]
fn the_documented_contracts_equal_the_advertised_ones() {
    let markdown = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/mcp-tools.md"
    ))
    .expect("docs/mcp-tools.md must exist");

    let documented: Vec<Value> = json_fences(&markdown)
        .into_iter()
        .map(|fence| serde_json::from_str(&fence).expect("fenced contract is valid JSON"))
        .collect();

    let advertised = app::mcp::tool::tool_definitions();

    assert_eq!(
        documented.len(),
        advertised.len(),
        "docs/mcp-tools.md must fence exactly one contract per tool"
    );

    for (documented, advertised) in documented.iter().zip(&advertised) {
        assert_eq!(
            documented, advertised,
            "contract for {} drifted from docs/mcp-tools.md",
            advertised["name"]
        );
    }
}
