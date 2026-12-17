
Routes live in `routes/*.kscript`, each with one `routes { ... }` block. `app.kscript` lists them in an `app { }` block, and `/api` comes from `prefix:`. To add a file, add `routes("routes/orders.kscript")` there and run `kscript lock app.kscript`. `kscript serve` runs `app.main` from `kscript.json`.

Only `kscript/routes` receives listener delegation through `"listen": true` in the manifest. Keep the lock and grant a listener at runtime.
