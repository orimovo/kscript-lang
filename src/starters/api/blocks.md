
Routes live in `routes/*.kscript`, each with one `routes { ... }` block. `main.kscript` lists them in a `bootstrap { }` block, and `/api` comes from `prefix:`. To add a file, add `routes("routes/orders.kscript")` there and run `kscript lock main.kscript`. `kscript serve` runs `main` from `kscript.json`.

Only `kscript/routes` receives listener delegation through `"listen": true` in the manifest. Keep the lock and grant a listener at runtime.
