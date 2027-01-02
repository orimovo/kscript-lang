# A struct says how it is read from JSON text

Milestone: native types, JSON (A-47, the compiler part). Rule: language.md, A struct read from JSON text.

Changed: `json field read function` in a struct. JSON writes the field alone, and a text or a whole number is read by the function at a typed boundary. The function runs as a `check:` function does: no host call, steps paid, and what it throws is `Type`.

Open: `math.Big` takes the line in kscript-libraries, and A-47 closes then. A whole number past `int` is still refused by `parseJson` (A-48). The editor completes the field after `json` and the reader after `read`. A typed `let` in a `try` does not catch the failure, as for every typed `let`.

Check: `cargo test --locked --features host --test it -- struct_json`.
