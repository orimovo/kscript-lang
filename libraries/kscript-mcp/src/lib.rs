//! Offline, read-only catalogue. No file access, subprocesses or network.
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};

const URI: &str = "kscript://language/calls";
const VERSION: &str = "2025-06-18";

fn reply(request: Value, catalog: &Value) -> Option<Value> {
    let id = request.get("id")?;
    let result = match request["method"].as_str() {
        Some("initialize") => {
            json!({"protocolVersion":VERSION,"capabilities":{"resources":{}},"serverInfo":{"name":"kscript","version":env!("CARGO_PKG_VERSION")}})
        }
        Some("ping") => json!({}),
        Some("resources/list") => {
            json!({"resources":[{"uri":URI,"name":"KScript call signatures","mimeType":"application/json"}]})
        }
        Some("resources/read") if request["params"]["uri"] == URI => {
            json!({"contents":[{"uri":URI,"mimeType":"application/json","text":catalog.to_string()}]})
        }
        other => {
            let (code, message) = if other == Some("resources/read") {
                (-32002, "Unknown resource")
            } else {
                (-32601, "Unknown method")
            };
            return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}));
        }
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

/// Serve the caller's catalogue over newline-delimited JSON-RPC until EOF.
/// A request exceeding 64 KiB (including the newline) terminates the session.
pub fn serve(mut input: impl BufRead, mut output: impl Write, catalog: &Value) -> io::Result<()> {
    const LIMIT: u64 = 64 * 1024;
    loop {
        let mut line = String::new();
        let n = input.by_ref().take(LIMIT + 1).read_line(&mut line)?;
        if n == 0 {
            return Ok(());
        }
        if n as u64 > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let response = match serde_json::from_str(&line) {
            Ok(request) => reply(request, catalog),
            Err(_) => Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
            ),
        };
        if let Some(value) = response {
            writeln!(output, "{value}")?;
            output.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replies(output: &[u8]) -> Vec<Value> {
        std::str::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn only_the_supplied_catalog_is_available() {
        let input = r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"resources/list"}
{"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":"kscript://language/calls"}}
{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":"file:///secret"}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"run"}}
"#;
        let mut output = vec![];
        let catalog = json!({"calls": ["example"]});
        serve(input.as_bytes(), &mut output, &catalog).unwrap();
        let replies = replies(&output);
        assert_eq!(replies.len(), 5);
        assert_eq!(replies[0]["result"]["protocolVersion"], VERSION);
        assert_eq!(
            replies[0]["result"]["capabilities"],
            json!({"resources":{}})
        );
        let resources = replies[1]["result"]["resources"].as_array().unwrap();
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0]["uri"], URI);
        assert_eq!(
            replies[2]["result"]["contents"][0]["text"],
            catalog.to_string()
        );
        assert_eq!(replies[3]["error"]["code"], -32002);
        assert_eq!(replies[4]["error"]["code"], -32601);
    }

    #[test]
    fn request_limit_is_per_line_and_stops_before_dispatch() {
        let ping = r#"{"jsonrpc":"2.0","id":"ok","method":"ping"}"#;
        let at_limit = format!("{ping:65535}\n");
        let over_limit = format!(" {at_limit}");
        let input = format!("bad json\n{at_limit}{over_limit}{ping}\n");
        let mut output = vec![];
        let error = serve(input.as_bytes(), &mut output, &Value::Null).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        let replies = replies(&output);
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0]["error"]["code"], -32700);
        assert_eq!(replies[1], json!({"jsonrpc":"2.0","id":"ok","result":{}}));
    }
}
