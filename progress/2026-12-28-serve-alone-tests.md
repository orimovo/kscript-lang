# A bare --serve listens on 127.0.0.1:8080

Since 15-146 `--serve` alone is taken, so `failed_configuration_revokes_all_grants`, the `io` serving test
and the `grants` attack case no longer expect it to be refused.

Check: `cargo test failed_configuration_revokes_all_grants`.
