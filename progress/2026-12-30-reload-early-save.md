# A save made while `serve` starts is taken over

The reload thread took its first file stamps after the site could already answer. A save before them was in the stamps, so nothing changed afterwards and the old program answered until the next save. An open WebSocket was never closed with 1012. This failed `tests/reload.py` of kscript-libraries on Windows twice (jobs 161531151177 and 163249231936).

The stamps are now taken before the site can be seen, and the first look reads the program's text whatever they say.

Cost: the first stamps are now taken before the site listens. Median time to `LISTENING` over 21 starts on Linux, before and after: 5.2 and 5.9 ms with no public files, 5.0 and 6.9 ms with 1,000, 5.8 and 51.5 ms with 10,000 (the most that are looked at). Without reload there is no change. A save made during the start is taken over at the first look, about half a second after the site listens.

```sh
cargo test --locked --features host,ide,fast-build --bin kscript -- reload::
python3 -B ../kscript-libraries/tests/reload.py target/release/kscript
```

Run on Linux: both commands. The new test fails without the change. With the reload thread delayed by 500 ms, the old program fails the socket check with the same timeout as on Windows, and the new one passes all of `reload.py`. Not run here: Windows and macOS. That a busy Windows runner delays the thread this way is inferred; the job logs do not show it.
