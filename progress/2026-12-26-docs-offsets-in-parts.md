# Doc comments of a struct in a contract part

`kscript describe kscript/<library>`, the docs pages and the MCP library resources took the offset of a struct's function from its contract part and read the entry file there. A library got another declaration's words, or the program panicked inside a two-byte letter (kscript/document).

Fixed in `src/docs.rs`: a function's comment is read in the file that declares it.

Check: `cargo nextest run --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -E 'test(describe_reads_a_doc_comment_in_the_part)'`.
