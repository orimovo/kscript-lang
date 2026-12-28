# Worker isolation with persistent HTTP

The worker test reads two successful responses to EOF. Ask for connection
closure on those requests so the three-second read deadline does not race
the keep-alive timer. Both backends still check the blocked upload, failure
isolation, response bodies and denied write. Linux and macOS failed on
03adc33a. The focused test passed locally with the pinned catalogue.

    KSCRIPT_CATALOG="$PWD/target/kscript-libraries-v1.json" KSCRIPT_REQUIRE_RELEASED_CATALOGUE=1 cargo test --locked --features host,fast-build,lsp --test it service_workers::two_workers
