# Follow-ups to make and new (K5)

- `make docker` and `make deploy` count a changing route as protected when its handler takes `auth.User` or uses `auth.browser`.
- The server recipe of a project with sign-in keeps the accounts (`identity` store), with a server library that knows that store. With an older one a note says so.
- A folder of `paths` in kscript.json that leads outside the project counts for nothing when `make` reads.
- `agents` in kscript.json refuses a name with `:`.
- `--template` lists the files that it copies, and the guide says so.

Checked: `cargo test open_routes`; `--test it -- make agents docs_drift`; a local catalogue with kscript-server 0.6.3, `make app --api`, `make docker --add`, `deploy --lock`, `deploy --env NAME --plan`. Not checked: an image build (no Docker here).

Left: a route whose handler checks the user in another way still counts as open.
