# One import for several libraries

- A library can offer other libraries: `export import "kscript/html" as html`. After `import "kscript/website" as web`, a file uses `web.html` and writes `view`, `component` and `routes` bare. The user decided this on 2026-12-24. [Design](../docs/packages.md#decision-one-import-for-several-libraries).
- A member is loaded, locked and checked for grants only when code names it. It is the same module as a direct import.
- A bundle grants nothing. `KS_GRANT` inside a library is now shown at the line of your file that brought it in, with the JSON to add.
- ⚠️ `kscript lib add` installs the shared packages of every library, not only of a bundle, and lists the permissions they need. New: `kscript lib remove` and `kscript lib why`.
- New codes: `KS_REEXPORT`, `KS_MEMBER_AMBIGUOUS`.
- The editor completes, hovers and navigates through members and reads block words of a bundle.
- Production CLI: 2,721,608 to 2,720,616 bytes. [What was trimmed](../docs/performance.md#trimming-the-cli-without-slowing-it).
- Not done: `kscript/website` itself is in kscript-libraries and needs the release after 0.16.0. The guides and `make app` keep direct imports until a catalogue has it.
- Independent security review (24 December): no way around a permission or the lock. Four problems fixed, each with a test: a member may not be named `bootstrap`, `lib remove` takes out a broken package too, `lib add` names a package whose folder is incomplete, a package named twice is removed once. [Details](../SCRATCHPAD.md) under BUNDLE-1.
- Check: `cargo test --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --test it library_bundles::` and `lsp::protocol::members`.
