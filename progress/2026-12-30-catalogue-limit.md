# The catalogue can be 16 MiB

The CLI, the installers, setup and `tools/catalogue.py` now take a library catalogue of up to 16 MiB, was 4 MiB. It is 3.4 MB today.

## Measured

Linux x64, signed release build, median of 30 runs, peak RAM of the process.

| Command | 3.4 MB catalogue | 16 MiB catalogue |
| --- | --- | --- |
| `kscript --version` | 1.3 ms, 4.6 MiB | 1.3 ms, 4.6 MiB |
| Small script | 1.5 ms, 8.9 MiB | 1.4 ms, 8.9 MiB |
| `kscript --verify-libraries` | 17.7 ms, 12.7 MiB | 60.0 ms, 36.8 MiB |
| `kscript lib add kscript/html` | 19.3 ms, 15.8 MiB | 68.3 ms, 41.1 MiB |

## Checks

`cargo test --all-features --test it catalogue::` reads a catalogue of 16 MiB and refuses one byte more.

`python3 -B -m unittest discover -s tools -p test_publish_release.py` publishes a setup of 32 MiB and refuses one byte more.

## Gaps

* ⚠️ Released KScript up to 0.22.1 takes 4 MiB, so no release of the libraries can pass that yet. The signer of kscript-libraries takes the same until its pin moves.
* ⚠️ The developer setup holds the catalogue and is 26.4 MB in 0.22.1 (Linux x64). Installed `kscript update` commands refuse a setup above 32 MiB, so a catalogue above about 10 MB would not ship inside setup. A release now stops before it publishes a setup above 32 MiB ([publish_release.sh](../tools/publish_release.sh)).
* Not run: Windows, macOS, the installer test with a catalogue above 4 MiB.
