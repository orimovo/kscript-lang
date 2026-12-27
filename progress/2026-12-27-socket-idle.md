# Socket idle boundary

Milestone 0, host checks. The hand-driven clock verifies an idle socket is quiet at 299,999 and 300,000 ms. At 300,001 ms the client sees the policy close and the application receives exactly one close event. The default and production socket implementation are unchanged.

`cargo test --locked --features host,fast-build --bin kscript sockets::tests::clock::` passed all 22 clock tests locally. Hosted platform checks and the libraries integration tests remain separate.
