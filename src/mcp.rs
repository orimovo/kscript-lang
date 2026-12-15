// Offline, read-only catalogue. No file access, subprocesses or network.
use crate::frontend::catalog;
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};

const URI: &str = "kscript://language/calls";
const VERSION: &str = "2025-06-18";

fn reply(request: Value) -> Option<Value> {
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
            json!({"contents":[{"uri":URI,"mimeType":"application/json","text":catalog().to_string()}]})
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

pub fn serve(mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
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
            Ok(request) => reply(request),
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
    #[test]
    fn transcript() {
        let input = r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":"kscript://language/calls"}}
{"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":"file:///secret"}}
"#;
        let mut output = vec![];
        serve(input.as_bytes(), &mut output).unwrap();
        let replies: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["result"]["protocolVersion"], VERSION);
        assert_eq!(
            replies[1]["result"]["contents"][0]["text"],
            catalog().to_string()
        );
        assert_eq!(replies[2]["error"]["code"], -32002);
    }
}
