# The build checks each template delta

**Change.** `build.rs` applies every delta it writes and fails when the result is not the template. The unit test compared only the templates of the test build, not of the release build that ships.

**Check.** With `apply` broken on purpose, `cargo build` fails at `medium.delta does not give back the template` or the delta beside it.
