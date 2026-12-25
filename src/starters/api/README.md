# Invoice API

```sh
kscript check main.kscript --locked
kscript test
kscript serve --locked
```

Use a second terminal to try the read-only routes.

```sh
curl http://127.0.0.1:8000/health
curl 'http://127.0.0.1:8000/api/invoices/1?seats=2'
```

Invoice 1 costs GBP12.50 per seat and defaults to three seats. A request for two seats returns `{"id":1,"seats":2,"total":"GBP25.00"}`. A duplicate or invalid seat count returns HTTP 422. Other invoice IDs return HTTP 404.

The entry point owns the listener. The routes in `routes/api.kscript` accept GET and HEAD. The controller validates the query before `models/invoice.kscript` computes the total with the native `money` type. The example stores no data.

Stop with Ctrl+C. After reviewing edits to imports or imported files, run `kscript lock main.kscript`. Commit `libraries/` with your source, manifest and lock for offline builds.

Routes live in `routes/*.kscript`, each with one `routes { ... }` block. `main.kscript` lists them in a `bootstrap { }` block, and `/api` comes from `prefix:`. To add a file, add `routes("routes/orders.kscript")` there and run `kscript lock main.kscript`. `kscript serve` runs `main` from `kscript.json`.

Only `kscript/routes` receives listener delegation through `"listen": true` in the manifest. Keep the lock and grant a listener at runtime.
