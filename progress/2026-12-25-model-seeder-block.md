# A model's seeder is a block where the database library runs blocks

- Fixed: with a `kscript/database` that has `db seed`, `kscript make model ... --all` failed with `KS_MODULE_BODY`. The library imports each file of `database/seeders`, and the generated file was a script. It is now an `export seeder` block. With an older library it stays a script.
- Check: `KSCRIPT_CATALOG=<catalogue with db seed> cargo test --features host,mcp,fmt,lsp,debug,ide --test it -- a_model_gets_the_seeder`.
- ⚠️ Open: `kscript make seeder NAME` without `--model` still writes `fn rows()`. With the same library that file stops every `db` command. kscript-lang#386 changes that template.
