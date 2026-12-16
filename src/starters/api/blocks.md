
Try `curl http://127.0.0.1:8000/ping` for a plain-text response. The `routes` block in `main.kscript` reuses the incoming request. The invoice dispatcher handles the other paths and selects the response status and content type.

Only `kscript/routes` receives listener delegation through `"listen": true` in the manifest. Keep the lock and grant a listener at runtime.
