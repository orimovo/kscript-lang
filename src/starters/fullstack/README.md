# Invoice preview

```sh
kscript check main.kscript --locked
kscript test
kscript serve --locked
```

Open [the invoice preview](http://127.0.0.1:8000/) in a browser. Enter a seat count from 1 to 1000. **Recalculate** renders the page and **View JSON** opens the API result for the same count.

Try [four seats](http://127.0.0.1:8000/?seats=4) and [the matching API request](http://127.0.0.1:8000/api/invoices/1?seats=4). Both show GBP50.00. The read-only preview stores no data. The health check is at `/health`.

The handlers in `routes/` share the validator in `controllers/invoices.kscript` and the typed calculation in `models/invoice.kscript`. Edit `_components/invoice.kscript` to change the page. Keep text values in escaped HTML slots.

Stop with Ctrl+C. After reviewing edits to imports or imported files, run `kscript lock main.kscript`. Commit `libraries/` with your source, manifest and lock for offline builds.

Routes live in `routes/*.kscript`, each with one `routes { ... }` block. `main.kscript` lists them in a `bootstrap { }` block, and `/api` comes from `prefix:`. To add a file, add `routes("routes/orders.kscript")` there and run `kscript lock main.kscript`. `kscript serve` runs `main` from `kscript.json`.

Only `kscript/routes` receives listener delegation through `"listen": true` in the manifest. Keep the lock and grant a listener at runtime.
