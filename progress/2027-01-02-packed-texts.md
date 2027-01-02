# Message texts are packed

2 January 2027. The production command had 8.5 KB left of its 3,220,000 bytes.

| Change | What you see |
| --- | --- |
| Messages and help texts of the shipped command stand packed in it | The same words. About 25 KB smaller |
| A new message is written `text!("…")` | [The rule](../docs/performance.md#packed-message-texts) |

Check: `cargo test --locked --features host --bin kscript texts::`. The error table of the docs is the same as before.

Not measured: Windows, macOS, and arm64 sizes.
