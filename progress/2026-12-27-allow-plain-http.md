# An application can let its provider ask named servers without TLS

`allowPlainHttp` in the project's `kscript.json`, decided by the owner of the project so that a developer can get past the private-network rule of `kscript-services` 0.1.0-rc.44. It is in the host because the list has to be in the lock and reach the provider past the program.

Check: `cargo test --test it plain_http`. By hand on Linux, with the provider of the kscript-libraries branch `feat/k7-data` and a RustFS container at a private address without `privateNetwork`: refused without the key, `KS_LOCK_DRIFT` when added without a new lock, served and warned after it, the same for a built program.

Reviewed for security. Buckets on one origin share the permission, and `kscript test --service` does not pass the list.

## Release note

`kscript/run` turns `privateNetwork` on for a Docker setup with Meilisearch or RustFS. That also allows Redis and PostgreSQL without TLS on private addresses of that network.
